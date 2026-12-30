# Music.app → Y2Reborn: device-initiated music synchronization

**Implementation plan for coding agents — 2026-12-26**

Status: proposed architecture, not an implementation or source audit. Validate the current downstream repositories, macOS scripting interface, and actual Y2 hardware before choosing concrete integration points.

## 1. Intent and non-goals

The owner has an existing, functional macOS Music.app library containing approximately 120 GB of historical music, of which roughly 20 GB is desirable on a portable player. Its files already reside on an external SSD:

```
/Volumes/MUSIC/Music/iTunes/Music/<artist>/<album>/<track>
```

Music.app already sees and plays the files. Preserve it as the authoritative source of playlists, ratings, and play history; do not migrate the library, relocate files, re-import tracks, or force a switch to a different music manager. No duplicate master music library is needed.

The Innioasis Y2 runs the owner's downstream forks of Y2Linux and Y2Reborn. Reborn is written in Rust. The target experience is deliberately simple:

1. Curate music on the Mac using existing smart and ordinary playlists.
2. On the Y2, select **Sync Music** and press Select.
3. The device pulls its designated music and playlists from the Mac.
4. Reborn resumes normal offline playback. Repeat whenever desired.

No desktop GUI must be opened, no manual copy, no shell or keyboard on the Y2, no cloud service, no proprietary iPod database, no new audio player, no Lua, no requirement to run Navidrome. Do not make streaming or full remote-library browsing prerequisites. No MTP role reversal: ordinary MTP over USB makes the Mac the initiator, whereas the desired Y2 app must initiate the operation. The application protocol is transport-independent HTTP(S); Wi-Fi first, USB Ethernet only after verifying Mac/Y2 compatibility.

## 2. Architecture and boundaries

```
    Mac (existing Music.app; the music drive is mounted)
      Music.app   <--- Apple Events / AppleScript --->  bridge
      music files <--- restricted read-only access --->    |
                                                          | OpenSubsonic over TLS
                                                          v
    Y2               native Rust sync/reconcile engine
                                |             |
                   managed MP3/M3U files    state/journal
                                |
                      Reborn existing library scanner
```

- Mac bridge: minimal local background service, running under the logged-in user with macOS Automation consent for Music.app. Native Rust for portable service logic, with a small AppleScript/Apple Events adapter if required by the macOS API. Use a LaunchAgent, not a root LaunchDaemon; do not bypass TCC or require root. A command-line diagnostic/setup mode is acceptable; no desktop GUI.
- The bridge evaluates existing Music.app playlists and publishes the selected local files via a narrowly scoped, documented subset of OpenSubsonic. It does not implement streaming service discovery, a second music database, album management, or a music editor.
- Device: an independently testable Rust sync crate with a thin native Reborn UI adapter. Prefer current dependencies, logging, storage conventions, async/runtime, and screen patterns of the fork. If app packaging is preferable, support the same engine behind a native launchable app without replacing Reborn.
- Reborn continues to own playback, indexing, and local playlists. The sync engine consumes the server's evaluated playlist membership, not the rules that computed it.
- Reuse standard OpenSubsonic endpoints so a third party can instead point the Y2 at Navidrome or a compatible server. A custom manifest/version extension may be negotiated but must not be required for basic standards-compatible sync. Do not claim full OpenSubsonic compliance without conformance tests.

### First prototype choice

Start with a read-only Music.app bridge and an offline pull of one selected playlist. Do not require reverse synchronization or a generic plugin ecosystem to prove the feature. Default to a smart playlist named `Y2 Sync`; this is a proposed convention, not a requirement. Permit multiple explicitly allowed playlists later. Never expose the complete archive by default.

## 3. Prior art to inspect

| Project / spec | Relevant ideas | Reuse conditions |
|---|---|---|
| [q2-subsonic](https://github.com/andsuor/q2-subsonic) | Native Shanling Q2 pull sync, deduplication, capacity checks, incremental downloads, scoped cleanup, M3U, library refresh, resume | Go, MIT. Closest functional reference; inspect actual code and tests, not only README. |
| [HifiMule](https://github.com/HifiMule/HifiMule) | Rust reconciliation, manifest tracking, device sync, auto-fill, scrobbles, rating sync | GPL-2.0 per repo metadata; verify compatibility before any code reuse; otherwise use independently implemented behavior. |
| [SyncMusic](https://github.com/Bionded/SyncMusic) | Rules, media-server interoperability, bidirectional playback/rating sync, HiBy device app | Reference architecture; verify license before reuse. |
| [opensubsonic-rs](https://github.com/M0Rf30/opensubsonic-rs) | Existing Rust REST API client | Apache-2.0/MIT; audit dependencies/API coverage/target builds first. |
| [OpenSubsonic endpoint list](https://opensubsonic.netlify.app/docs/endpoints/) | Interoperable API contract | Normative API reference, verify current endpoint schema. |
| [Navidrome](https://www.navidrome.org/docs/overview/) | Independent test server and alternate backend; [smart playlists](https://www.navidrome.org/docs/usage/smartplaylists/) | Optional, not needed in the owner's setup. |
| [Upstream Y2Reborn](https://github.com/SchulzCode/Y2Reborn) | Local SQLite index, M3U/M3U8 playlist support, click-wheel UI | Confirm on downstream code; upstream behavior is not proof of fork behavior. |
| [Upstream Y2Linux install documentation](https://github.com/SchulzCode/Y2Linux/blob/main/docs/INSTALL.md) | USB Ethernet plus MTP, device network addressing | Verify actual downstream image and macOS USB networking before promising it. |

Do not blindly vendor entire projects. Pin evaluated dependency revisions, record licenses and design evidence, and reuse existing Reborn utilities wherever appropriate. Prior-art features were identified from published project documentation; they have not been validated by a source-level audit or device tests.

## 4. Milestone 0 — prove the integration points

Read-only discovery before code changes:

- Inspect `unxmaal/Y2Linux` and `unxmaal/Y2Reborn` local checkouts, actual build/CI files, existing HTTP clients/TLS configuration, state locations, library/indexer, playlist handling, background job scheduling, power transitions and application host.
- Determine actual target architecture/ABI, available RAM, storage mount and filesystem types, available root/state paths, trusted CA setup, and emulator coverage. Do not assume Debian or a specific mount path from earlier versions.
- Find a safe native UI entry and background job mechanism. Prefer a small upstreamable feature or independently testable crate rather than scattering platform-specific logic across the player.
- Verify Music.app access under the same logged-in macOS user that owns the current library. Read-only first:

```sh
osascript -e 'tell application "Music" to get name of every user playlist'
osascript -e 'tell application "Music" to count (every file track whose rating > 0)'
```

- Inspect the actual Music.app scripting dictionary for playlist persistent IDs, track persistent IDs, local location, rating, played count, played date, duration, file size and other supported fields. Check smart playlist enumeration, Unicode, duplicates, missing/offline files, cloud-only entries, and automation permission behavior. Batch reads efficiently; do not issue one osascript process per track.
- Confirm the existing files still resolve to the path the user gave. The bridge must not trigger Music.app file organization, consolidation, or import; no writing to the archive in the first milestone.
- Benchmark representative playlist queries (~20 GB selection), repeated unchanged queries, actual transfer speeds, free space reporting, and Reborn scanning. Establish baselines; do not promise throughput without measurements.

Acceptance: repeatable evidence of source playlist membership, readable files, a Rust build for the real target, and a documented safe Reborn rescan integration path. If Apple Events cannot expose the intended data, fall back to a user-authorized library/playlist export; do not scrape undocumented Music.app databases as the default.

## 5. Milestone 1 — macOS bridge (read-only)

### 5.1 Configuration and startup

A minimal configuration stored outside the media tree, with:

- Approved library instance identity (generated and persisted during setup).
- Allowlisted playlists, preferably bound to persistent IDs after the owner initially chooses a name.
- Authorized media root: `/Volumes/MUSIC/Music/iTunes/Music`.
- Music drive volume identity (verify actual volume UUID or equivalent stable identifier at setup; mounting a different drive under the same path must not pass).
- Listener address/port, TLS identity, restricted authentication credentials.
- Explicit local-only/offline behavior if the drive, Music.app, or the user session is unavailable.

Use mDNS only if useful for discovery, not as an authentication mechanism. Pair once via a phone/Mac setup flow or config file; a future pin/QR-based provisioning flow may build on Reborn's existing Wi-Fi sharing UX. No complicated address entry on the click wheel. No broad public listener, no automatic opening of router/firewall ports.

### 5.2 Read adapter contract

Implement a trait/interface for the provider so Rust tests can use a fake library:

- Enumerate approved playlists; obtain playlist ID/name and ordered track membership.
- Resolve local file track IDs to metadata and authorized path.
- Read file length and a content version when possible; return a stream, not a memory buffer.
- Distinguish successful empty playlist from timeout, missing playlist, permission denial, stale snapshot, missing drive or unavailable track.

Use opaque, stable server IDs derived from a library-instance ID plus Music.app persistent IDs, not filenames or absolute paths. Keep identity separate from file revision and display metadata. Persistent IDs are not guaranteed to survive arbitrary library rebuilds; a changed library instance requires explicit relinking, not automatic deletion.

Serialize/limit expensive Apple Events; avoid restarting Music.app or opening its window repeatedly. Cache complete snapshots for reasonable performance, but on requested sync refresh or clearly mark stale. Capture ordered membership including repeated tracks. Exclude streaming-only or inaccessible files and report them; a partial result must never be represented as complete desired state.

### 5.3 Minimal API

Implement and test normalized `/rest/<method>` (and optional `.view` alias where appropriate), consistent standard response envelopes, version and error behavior:

| Endpoint | Required behavior |
|---|---|
| `ping` | Authenticate; prove service identity/availability. |
| `getOpenSubsonicExtensions` | Advertise only implemented extensions, including API-key auth if supported. |
| `getPlaylists` | List only approved playlists. |
| `getPlaylist` | Return ordered members, IDs and standard metadata fields for selected playlist. |
| `getSong` | Resolve permitted track metadata (if client needs it). |
| `download` | Serve original, untranscoded local bytes by opaque authorized track ID. |
| `getCoverArt` | Optional; embedded MP3 art may suffice for MVP. |

Support the standard response JSON format, original media type, sane content lengths, and proper error responses; protocol errors can come in HTTP 200 responses and must not be mistaken for audio. Implement Range/206 and validators if supported; otherwise restart partial downloads. Do not advertise range/resume support that is absent. Check API auth rules against the spec; use authenticated TLS regardless of token scheme.

Optional negotiated extension: snapshot generation, per-track content checksum and source health, to allow robust no-op detection and an extra completeness signal. For generic servers lacking checksums, use available metadata/version/size conservatively; allow explicit refresh and document that equal-size changes may not be detectable. Never invent strong hash guarantees from filenames or timestamps.

### 5.4 Security

- Only serve authorized file IDs derived from approved playlist membership. No arbitrary path endpoint, directory traversal, URL-based download proxies, or directory browsing. Canonicalize/validate paths beneath the configured root, deny symlink escapes/races, and ensure the intended file/volume is still open. Never serve local paths, secrets or unnecessary metadata to client logs.
- Dedicated, revocable least-privilege credential stored in macOS Keychain or a restricted user state directory; device secrets stored in protected internal storage, not removable exFAT. Redact credentials from query strings, access logs, redirect URLs and crash reports. Avoid logging or storing plaintext password unnecessarily.
- Use a normal trusted TLS chain or an explicitly paired self-signed public-key/certificate pin; reject changed identity before transfer. Do not silently accept untrusted certificates. Document verification and rotation/re-pairing.
- Read-only bridge credentials and permission scope for MVP. No remote filesystem writes, arbitrary AppleScript input, shell interpolation, or unauthenticated method dispatch. Validate IDs and size limits. Use argument-safe subprocess invocation.
- Rate/concurrency limits, request timeouts, bounded memory, limited client visibility. Never silently bind to all interfaces; select the intended LAN/USB interface explicitly. A server health failure is not an empty playlist.
- Apple Events permission denial, unplugging the music drive, drive rename, duplicate mount, sleep/restart and app unavailable all produce explicit errors; never publish an empty authoritative snapshot because of them.

Acceptance: a disposable fixture playlist with Unicode and duplicate entries is visible to a standard client; correct files are fetched byte-for-byte; attempts to retrieve nonapproved files fail; unplugging the music drive yields a failure rather than empty desired state.

## 6. Milestone 2 — independent Rust pull-sync engine

### 6.1 Model

A configured source is a stable server identity, credential reference, subscribed playlist IDs, chosen storage root and local policy. A song is keyed by source identity + opaque track ID, not the title. Track file version/generation and ownership separately; a track in several selected playlists has one managed file, but each playlist retains ordering and repeated entries.

Represent desired state as a validated snapshot. Compute a **pure plan** of keep/download/replace/remove/playlist updates against verified filesystem and managed state; no I/O during plan calculation. Keep state durable (SQLite if it fits existing conventions, otherwise a crash-safe manifest) and fail closed on corrupt/unknown ownership. Never accept a partial result as authoritative. Fetch each selected playlist successfully and verify the source before permitting deletion. For generic servers lacking snapshot generations, recheck membership before any destructive commit if it may have changed; do not claim atomic remote snapshots.

Make the engine independent of Reborn UI:

```
SyncProvider ---> fetch desired state
LocalInventory -> inspect owned files and free space
Reconciler ----> deterministic plan
Executor ------> stage, verify, commit, journal
LibraryHook ---> Reborn scan when safe
ProgressSink --> UI, logs, test observer
```

### 6.2 Paths and state

Select a dedicated managed directory under the verified media storage (e.g. `Music/Sync/<source-id>/`) and a distinct managed playlist namespace. Determine paths according to real Reborn indexing and SD mount conventions, not this example. Generate safe deterministic filenames with collision-resistant track identifiers and bounded lengths; sanitize control characters, path separators, FAT/exFAT reserved names and normalization/case collisions. Never trust server-provided paths. Prevent symlink escapes on all filesystem operations. Do not overwrite user-created music or playlists even when names collide.

Use staged files outside scanned paths, respecting same-filesystem atomic rename requirements. M3U8 files should use UTF-8 and paths relative to the playlist's actual location; preserve order/duplicates, avoid newline injection, write temp + replace atomically. Reuse existing Reborn playlist APIs if they ensure the same properties. Only one sync at a time per device/storage.

### 6.3 Reconciliation lifecycle

1. Check network, TLS identity, authentication, expected source and destination storage identity; lock against concurrent sync.
2. Fetch and validate a full selection snapshot. Failed, absent, ambiguous or truncated responses abort before filesystem modifications. Explicitly distinguish an intentionally empty selection; require deletion confirmation for unexpected empty or unusually large removals.
3. Inspect managed inventory; calculate deterministic delta and preflight peak disk usage, including staging, safety margin, old versions and artwork. Allow a configured library budget, not just available bytes. Do not delete old content early to make room in MVP; present a clear insufficient-space error.
4. Download bounded concurrent streams into temp files; verify expected media response, length, validators, checksums where provided. No whole-file buffering. Use safe cancellation checks and bounded retries/backoff; resume only with matching content version and valid Range response. If unsupported or uncertain, restart that file.
5. Ensure the source and storage identity remain valid. Commit verified files with atomic rename where supported and durable intent/commit records. Preserve old versions until replacement is verified. Do not claim a global transaction on a filesystem that cannot provide one; journal operations so startup recovery completes or safely rolls back.
6. Once required downloads have succeeded, atomically publish M3U8 files; reconcile managed state. Recheck plan completeness/generation before cleanup. Delete only previously recorded owned, unmodified files no longer referenced by any selected playlist. If files were changed externally or ownership is uncertain, preserve and report them. Never touch user-owned directories or playlists. Allow cancel/retry without destructive partial cleanup.
7. Trigger the existing Reborn incremental scan through its real supported mechanism. Verify new files are indexed and playlists usable. Playback must remain responsive; defer conflicting scans or deletion of an actively playing file until safe.
8. Persist success or failure and progress visible to the device owner. Re-running unchanged successful state transfers no audio and writes no redundant playlists.

Power-loss recovery must cover every durable transition. On restart, recover owned staging/intent records without assuming a completed generation; preserve the last playable collection wherever practicable, report incomplete playlist updates, and allow retry. Avoid deleting data due to a corrupt journal; provide diagnostic/rebuild/adoption tooling that is explicitly non-destructive.

### 6.4 UI requirements

Native Reborn screen accessible from an existing appropriate menu. No keyboard dependence for ordinary operation.

- **Sync Music**: press Select to run the configured sync immediately.
- During sync: show progress, track count/bytes, current action, and cancel; support background operation only if current platform power and job lifecycle permit.
- Success: short summary, e.g. `+47 tracks · −12 · Updated 3 playlists`; show last successful sync time.
- Failure: normal music library is still playable; concise reason and retry. Details/log export available separately.
- Rare confirmations only for destructive unusual conditions or re-pairing. Normal changes require one button, not a wizard.
- Never report success before transfers, playlist commit and requested reindex actually succeed; distinguish `downloaded; index pending` if asynchronous.

## 7. Milestone 3 — interoperability and integration

- Implement the native engine initially against a fixture HTTP server, then the actual macOS bridge, then at least one independent OpenSubsonic-compatible server (e.g. test Navidrome instance).
- Add contract tests for JSON envelopes, auth schemes, all used fields and error cases. Negotiate optional extensions and observe server differences.
- Integrate into Reborn without forcing users to enable network sync. The feature must not alter or slow the normal offline boot/playback path.
- Confirm the emulator supports relevant network and filesystem operations; run emulator tests in CI and physical-device tests for suspend, sleep, battery use, storage removals, UI, and throughput. If USB Ethernet works on macOS, run the exact same HTTP client over it; no new protocol or MTP dependency.
- Scope performance: no full 120 GB synchronization or full-library rehash on every button press. Fetch evaluated ~20 GB selection metadata; do not download audio already current. Limit concurrency according to measured CPU/memory/thermal limits. Benchmark first transfer and no-op/delta sync; publish measured device-specific results.

## 8. Milestone 4 — reverse sync (optional, after read-only release)

> Changed 2026-12-27: plays and skips are core, not optional, because the owner's smart playlists rotate on them. A rule engine of our own is added. See `RUNBOOK.md` 1.1 (9 to 12), 2.5, 2.6 and stages H and Q. Only ratings stay optional.

Restore the valuable part of the old iTunes model: on-device judgments feed future smart playlists. First inspect Reborn's existing playback events, favorites and persistent state and Music.app's actual writable AppleScript properties.

- Ratings: native five-star rating in Reborn, use Music.app 0–100 rating conversion (20 per star), preserve explicit unrated vs intentional clearing. Verify behavior with disposable tracks. Map to OpenSubsonic `setRating` (0 clears) and optionally `star`/`unstar` for favorites. Any favorite-to-rating mapping must be explicit.
- Listening events: record unique event ID, track ID/source, UTC time, duration/threshold, state. Define a completed-play policy before testing; don't count seek or short skips as full listens. Skip count is optional and cannot be assumed supported by standard OpenSubsonic.
- Use `scrobble` with original timestamp and completed-play submission rather than repeatedly overwriting absolute play counts. Verify whether current Music.app actually permits safe updates to play count and played date; preserve newer dates and concurrent Mac playback as far as adapter allows. Use opt-in writeback, separate permission scope and no writes during initial deployment.
- Persist an outbox across reboots; acknowledge and retire events only after success. Standard OpenSubsonic scrobble has no mandated exactly-once idempotency key: retries after ambiguous network completion may double-count. Do not claim exactly-once behavior. In the Mac bridge, prefer a negotiated unique-event-ID extension with durable receipt/intent records, serialized mutations and explicit ambiguous-state handling; external Apple Events/database commits aren't atomic, so reconcile or ask on ambiguity rather than blind increments. For generic servers document and implement a conservative retry policy.
- Rating conflicts: compare last synchronized base and current values; implement documented deterministic policy or preserve conflicted values for review. Avoid surprising changes caused by stale cached device ratings. The safest default is explicit user changes only; do not push inferred ratings.
- Push recorded changes before evaluating refreshed smart playlists, provided the user opts into reverse sync; if submission fails, keep it queued and do not misreport success. Ensure removed tracks' unsent history remains queued. No sync feedback loops.

Acceptance: rate/listen offline, reboot, reconnect, propagate once under normal acknowledgments, observe Music.app smart playlist membership change, then pull the updated selection. Record and test ambiguous acknowledgement limitations.

## 9. TDD and adversarial acceptance gates

Write failing tests for each behavior before implementation. No milestone is done solely because a README, demo, or log says so.

| Test class | Required cases |
|---|---|
| Planner | Empty valid selection vs unavailable result; 1,000+ songs; duplicates within/across playlists; ID/name changes; missing playlist; corrupt metadata; stable no-op; changed content. |
| Safety | Unmanaged files/playlist preserved; wrong music drive or SD volume; missing drive midway; changed source identity; malicious path, URL, symlink, filename, size; large unexpected deletion; stale/incomplete playlist; corrupt manifest. |
| Network | Auth failure, bad TLS pin, malformed JSON, XML/JSON error masquerading as audio, HTTP 200 error envelope, timeout, short transfer, ignored Range, checksum mismatch, transient error, exponential retry cap, cancel. |
| Persistence | Crash/reboot before/after each file rename, journal write, playlist publication, cleanup and reindex; idempotent recovery; duplicate synchronization invocation; partial transfer across restart. |
| Capacity | Storage full before/during transfer; replacement requires peak space; missing/remounted SD; no early deletion; bounded memory and staging. |
| UI / hardware | Buttons only, one-press normal sync, scroll responsiveness, audio during sync, safe cancellation, sleep/wake, battery and real network behavior; errors clearly reported. |
| macOS | Automation consent denied, app quit, library changed or inaccessible, the music drive unplugged, user logs out, cloud-only files, idempotent read-only requests; no modifications to original tracks. |
| Interop | Own bridge + independent server, correct playlist order, original audio byte equality, stable IDs and capability negotiation. |
| Reverse sync | Durable pending events, retry after lost acknowledgement, monotonic played date, conflict handling, no duplicate under documented guarantee, no unrequested rating changes. |

Use fake providers and temp directories for unit tests; actual media fixtures must be generated, public domain or user-provided. HTTP tests use a local controlled test server; use deterministic clock and fault injection. End-to-end tests run on a disposable test playlist/library and a disposable emulator or spare SD image, never the production archive without authorization. Keep actual source/version references and commands in the test report.

CI should build the standalone engine for the host and discovered Y2 target, exercise unit/contract/fault-injection tests, and run existing display/emulator smoke tests. Add regression tests in the existing downstream/upstream project conventions; do not replace the existing build system.

## 10. Delivery order and definition of done

1. **Discovery:** source inspection, Music.app dictionary probe, volume identities, integration decision and baseline results.
2. **Bridge MVP:** read-only playlist enumeration + original-file downloads on the Mac.
3. **Standalone engine:** pure planner, executor, ownership, recovery, M3U8; local fixtures.
4. **End-to-end:** one playlist over Wi-Fi, verify files and Reborn index; repeat without downloading audio; remove a track and verify only managed file is cleaned after successful sync.
5. **Native UI:** mash one button; success/failure/cancel; playback and power regressions tested.
6. **Interoperability:** second server, optional USB Ethernet, documented pairing and config.
7. **Reverse sync:** separate opt-in milestone with independent safety tests.

Each milestone should be independently reviewable, small enough to upstream where appropriate, with test commands, fixture descriptions, expected outputs and measured resource usage. Deliver a setup guide for the Mac LaunchAgent, a safe teardown procedure, logs/diagnostics, and reproducible emulator/target builds. Preserve the existing Music.app library, external drive, and Reborn offline behavior.

**MVP is done when the owner curates a smart playlist in the existing Music.app, presses Sync Music once on the Y2, and receives the correct incremental offline collection without opening a desktop GUI or moving the 120 GB archive.**

No source repositories have been changed by this plan. Actual AppleScript field availability, dependency suitability, hardware resource budgets, macOS USB Ethernet behavior and integration points are explicit validation tasks, not verified claims.
