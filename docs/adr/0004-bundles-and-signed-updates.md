# ADR 0004 — App bundles and signed updates

Status: proposed

Tracking: #7 (M5). Builds on [ADR 0002](0002-ipc-capabilities.md) and [ADR 0003](0003-app-origin-and-bridge.md).

## Context

Today the host serves any directory given with `--serve` and takes grants from `--grant`. Nothing says which files belong to an app, who published them, which capabilities the app expects, or whether a new copy may replace an old one. M5 needs a bundle format and an update check that a host can enforce. This first slice does not depend on Servo and does not change the host.

### Prior designs

- **The Update Framework (TUF)** ([spec 1.0.37](https://theupdateframework.github.io/specification/latest/), § 1.5.2 and § 2.1) lists the attacks an updater must resist: arbitrary installation, endless data, extraneous dependencies, fast-forward, indefinite freeze, malicious mirrors, mix-and-match, rollback, key compromise and wrong software. It splits trust across four roles: root, targets, snapshot and timestamp. Every metadata file has a version, which must never decrease, and an `expires` time, after which it is not trusted. Signing thresholds limit the damage from one stolen key.
- **minisign** ([format](https://jedisct1.github.io/minisign/)) and OpenBSD **signify** use Ed25519 with a short key id that selects the verifying key. minisign's "trusted comment" is signed too, so metadata such as a version cannot be altered. Its legacy mode signed raw data; new implementations must use the prehashed mode.
- **Tauri's updater** ([docs](https://v2.tauri.app/plugin/updater/)) verifies minisign signatures against a public key embedded in the app's config. This "cannot be disabled". It installs only versions greater than the current one unless the app overrides the comparator. It has no expiry or freeze protection and no built-in key rotation, and losing the key means existing installs can no longer be updated.
- **Electron**'s built-in updater relies on platform mechanisms. On macOS, Squirrel.Mac requires the app to be code-signed ([docs](https://www.electronjs.org/docs/latest/api/auto-updater)). Feeds may supply a hash and size, and downloads that don't match are discarded. Neither its updates guide nor the autoUpdater API page describes downgrade or freeze protection.
- **Sigstore** ([overview](https://docs.sigstore.dev/about/overview/)) signs with short-lived certificates bound to an OIDC identity (Fulcio) and records them in a transparency log (Rekor). It removes long-lived keys, but verification depends on Sigstore's root of trust and log. That is a heavy dependency for offline embedded devices in an alpha.

## Decision

Adopt a deliberately small subset of TUF: one signed document per release that combines TUF's *targets* metadata (file hashes) with a version and an expiry, signed with Ed25519 under pinned keys with a threshold. Defer TUF's separate snapshot and timestamp roles and its signed root rotation, and say so (see Not covered).

### Bundle layout

```text
<bundle>/
  .velarium/manifest.json     canonical manifest; these exact bytes are signed
  .velarium/signatures.json   detached signatures over the manifest
  index.html, assets/...      application files; every one is listed
```

ADR 0003's app origin never serves dot-segments, so the bundle directory can be mounted as is and its metadata is unreachable from the page.

### Manifest (format 1)

```json
{
  "format": 1,
  "app_id": "org.example.notes",
  "version": "1.2.3",
  "origin": "https://notes.velarium.localhost",
  "entry": "index.html",
  "expires": "2030-01-01T00:00:00Z",
  "capabilities": ["app.notes.read"],
  "files": [{ "path": "index.html", "size": 51, "sha256": "<64 lowercase hex>" }]
}
```

- **Strict parsing.** Unknown, missing, duplicate and mistyped fields are errors. Any other `format` is `unsupported_format`.
- **Canonical bytes.** The only accepted spelling is the crate's serialization: two-space pretty JSON in schema order, with lists sorted and unique, no escapes the serializer would not emit, and one trailing `\n`. A parsed manifest must re-serialize to exactly its input. So signed bytes and parsed meaning cannot diverge, and no separate JSON canonicalization scheme is needed.
- **`app_id`.** Reverse-DNS: 2 to 8 segments of `[a-z][a-z0-9-]*`, at most 128 characters.
- **`version`.** `MAJOR.MINOR.PATCH` in decimal `u32`s, with no leading zeros, compared numerically. Pre-release tags are excluded so that ordering never depends on SemVer's pre-release rules.
- **`origin`.** Exactly `https://<label>.velarium.localhost`, which is an ADR 0002 eligible origin and the form ADR 0003 mounts.
- **`expires`.** Exactly `YYYY-MM-DDTHH:MM:SSZ` (UTC).
- **`capabilities`.** ADR 0002 capability names. Prohibited namespaces are rejected, and `velarium.*` may be requested. These are requests: the host decides what to grant (see What the host must do).
- **`files`.** At most 10,000 files, each at most 64 MiB (the host's serving limit), and at most 2 GiB in total. The manifest itself is at most 4 MiB. `entry` must be listed.
- **Paths.** The path rules are stricter than ADR 0003's request rules, so every listed file can be served and means the same file on every supported file system:
  - 1 to 32 `/`-separated non-empty segments, at most 1024 bytes in total and 255 per segment;
  - ASCII letters, digits and `-_.~+@` only. There is nothing to percent-decode and no Unicode normalization (NFC/NFD) ambiguity, and there are no separators, drive letters, NTFS stream colons or NUL;
  - no segment starts with `.`, which excludes `.`, `..` and dot-files, or ends with `.`, since Windows drops trailing dots;
  - no Windows device names (`CON`, `PRN`, `AUX`, `NUL`, `COM0`–`COM9`, `LPT0`–`LPT9`), with any extension;
  - two paths that are equal after ASCII case folding conflict, as do a file and a directory with the same name (`a` and `a/b`), so a case-insensitive file system (NTFS, default APFS) cannot merge or shadow files.

### Signatures and keys

- **Algorithm.** Ed25519 via `ed25519-dalek` 3.0.0, using `verify_strict`, which rejects non-canonical and small-order components, so signatures cannot be mauled. Weak (small-order) public keys are rejected when loaded. Signing is deterministic (RFC 8032).
- **Message.** `"velarium.bundle.manifest.v1\n" || manifest bytes`. The domain prefix means a bundle signature can never be valid for anything else Velarium signs later. The manifest is small and bounded, so it is signed directly rather than prehashed. The file contents are bound through their SHA-256 digests (`sha2` 0.11).
- **Signature file.** `{"format":1,"signatures":[{"key_id","signature"}]}`. It is at most 16 KiB with at most 16 entries, and one entry per key id.
- **Key id.** The first 16 bytes of `SHA-256("velarium.bundle.key.v1\n" || public key)`. It is derived from the key, so it only selects which pinned key to try. Trust always comes from the key itself.
- **Trust root.** A host pins, per `app_id`, 1 to 32 public keys and a threshold. A manifest is trusted when at least *threshold* distinct pinned keys have valid signatures. Entries from unknown keys and invalid entries are not counted. Signatures are checked before the manifest is parsed, so unsigned input never reaches the schema parser beyond the size bounds.
- **Key files.** These are JSON with the key id, which must match the key. Secret keys are zeroized in memory. Their files are created with `create_new` (never overwritten) and mode 0600 on Unix. On Windows they inherit the directory's ACL.
- **Rotation (out of band).**
  1. Ship a host configuration that pins both the old key and the new key.
  2. Dual-sign releases: `velarium bundle sign` appends a signature.
  3. Drop the old key from the next host configuration.

  The same path handles revoking a compromised key. A threshold above 1 lets a publisher keep the keys on separate machines, so that one stolen key is not enough.

### Update decision

`check_update(installed, offered, now)` runs on a verified offer and stops at the first failure:

1. `now >= offered.expires` → `expired`. This applies even when nothing would be installed: an expired newest offer means the update source may be frozen.
2. A different `app_id` → `wrong_app`.
3. An older version → `rollback`.
4. A different origin → `origin_changed`. A changed origin would move the app's storage and its ADR 0002 grants to a different origin.
5. An identical manifest at the same version → `UpToDate`; a different manifest at that version → `version_conflict`. Publishers must increment the version even for expiry-only changes until a separate timestamp role is implemented.
5. Otherwise → `Install { added_capabilities }`, listing what the offer requests beyond the installed manifest.

### What the host must do (next slice)

This slice describes how the host should consume bundles. It does not change the host:

1. **Configuration.** Add a `--bundle DIR` mode beside `--serve`, plus a trust root configured out of band: pinned public key files and a threshold per `app_id`.
2. **Verify a private copy.** Copy the candidate bundle into a host-owned directory that other users cannot write. Run `verify_bundle_dir` on that copy, then `check_update` against persisted state. Serve only from the verified copy. Verifying in place and then serving would leave a time-of-check/time-of-use gap.
3. **Persist the highest version.** Store the highest version trusted per app, not just the installed one, so that reinstalling an old bundle is also a rollback. Install by atomic rename and keep the previous verified copy for local rollback after a failed start.
4. **Mount and grant.** Mount the manifest's `origin` with ADR 0003. Grant only capabilities that are both requested (`Manifest::requested_policy`) and allowed by host policy, with consent for `added_capabilities` on updates. Load `entry`.
5. **Refuse on any failure.** Refuse to install or start on any error, and keep running the previous verified version. Errors have stable codes.
6. **Add a CSP per app (ADR 0003 open item).** The manifest is the place to declare one. That needs a format 2 field and is deferred.

## Threats

### Covered

- **Arbitrary installation and wrong software.** Only manifests signed by a threshold of keys pinned for that `app_id` are trusted. Every file is hashed and listed, and unlisted files, dot-files, symbolic links and junctions are refused.
- **Mix-and-match.** One signature covers the version, origin, capabilities and every file digest. Files from different releases cannot be combined.
- **Rollback.** Older versions are refused, as long as the host persists the highest trusted version.
- **Fast-forward.** An attacker cannot inflate the version without a signing key.
- **Indefinite freeze.** This is bounded by `expires`. Once the newest offer has expired, the host reports it instead of trusting it.
- **Endless data.** Every input is size-bounded before parsing. Files are hashed in a bounded stream and cut off one byte past their listed size.
- **Malicious mirrors.** Verification does not depend on where a bundle came from.
- **Key compromise.** With threshold *k*, fewer than *k* stolen keys cannot sign a release.
- **Parser ambiguity.** Strict, canonical manifests, path rules that hold across file systems, and case-folding conflict checks.
- **Escalation through updates.** New capabilities are reported for consent, and the origin cannot change.

### Not covered (stated limits)

- **No signed root rotation or online revocation.** Keys change only through host configuration, unlike TUF's root chain. A stolen key, with threshold 1, is valid until every host's configuration drops it.
- **No separate timestamp or snapshot role.** Freeze protection is only as fine as the release's `expires`. Short expiries require frequent version increments and re-signing with the release key, which is usually kept offline. A TUF-style online timestamp key is the upgrade path.
- **No transparency log.** A malicious release signed with the real key is indistinguishable from a good one. Sigstore or Rekor could be added later.
- **Clock attacks.** Expiry trusts the host clock. A device whose clock can be set back can be frozen. Embedded hosts need a trusted time source.
- **Local administrator and TOCTOU.** Anyone who can write the host's verified copy, or its binary, is out of scope. Hard links inside a bundle are not detected. Hosts must copy, not link, into their own storage.
- **Secret key hygiene.** Hardware keys, passphrases and HSMs are not supported. Key files are plain JSON on disk.
- **Out of scope.** Delta updates, download transport, retries and update discovery are not part of this slice.

## Later work

- Wire bundles into the host, as above.
- Per-OS installers and platform code signing (Authenticode, Apple notarization, Linux package signatures), plus SBOM and third-party notices. These sign the Velarium host binary. This ADR signs app content and complements them; it does not replace them.
- Embedded Linux A/B integration.
- Expiry refreshed by a timestamp role.
- In-band key rotation.

## Evidence

- `crates/velarium-bundle`: unit tests, `tests/manifest.rs`, `tests/bundle_dir.rs` and `tests/conformance.rs`.
- `crates/velarium-cli/tests/bundle_cli.rs`: end-to-end tests of `velarium bundle`.
- `contracts/bundle/v1/vectors.json`: conformance vectors with published, test-only keys. Its signatures were checked independently with Node's OpenSSL-backed `crypto.verify` during development.
