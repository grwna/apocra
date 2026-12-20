# Invariants

Break one only deliberately, with the owner's agreement and updated docs.

## Secrets

1. A stored password or `Secret`-level entry is never displayed or placed in
   any control's text.
2. `Account` carries no password; `SecretEntry` carries `visible_value: None`
   unless its sealed level is `Visible`; plaintext password or non-visible
   secret value leaves `vault` only inside `with_password`/`with_secret`'s
   callback (or `reveal_secret` for `Visible`/`Hidden` entries only).
3. Keys and plaintext live in `SecretBuf`; platforms, emails, usernames, tag
   names, and secret names/keys/Visible values in `Zeroizing`.
4. At most one decrypted password or secret value is cached, and it is wiped on
   expiry, replacement, edit, delete, settings change and lock. Email and
   username copies do not use or disturb this cache.
5. Secret edit fields are listed in `SECRET_FIELDS` (including `ID_SECRET_VALUE`,
   221) and wiped when their page goes.
6. Nothing secret, and no platform, email, username, secret name/key/value or
   tag name, can be expressed in an `Event`.
7. Passwords, emails, usernames and secret values go on the clipboard only with
   the history, cloud and monitor exclusion formats.
8. The clipboard is cleared only if Apocra still owns it, and clearing is
   retried if it is busy. The app writes only four kinds of value to it:
   passwords, emails, usernames, and secret values.

## Storage

9. Every sensitive value is encrypted before it reaches SQLite.
10. Each ciphertext's AAD identifies vault, field and row.
11. Each encryption uses a fresh random nonce.
12. Multi-value updates that must agree (bulk renames, tag deletions across
    accounts and secrets, account/secret deletions with tombstones,
    master-password changes with `key_history`) are one transaction.
13. `secure_delete` and `synchronous = FULL` stay on.
14. Unauthenticated values from the file are bounded before use (KDF costs).
15. Damaged or forged security settings fall back to the defaults.
16. One damaged row does not stop the others loading.
17. `create` and `set_aside` never overwrite an existing file.

## Behaviour

18. Operations that change data fail with `Locked` while locked.
19. Changing the master password requires the current one.
20. Auto-lock is postponed only by deliberate input to Latchkey.
21. Locking removes all account data from both windows.
22. Every exit path under the app's control (quit, X, console close, session end)
    clears the clipboard first.
23. Nothing polls while idle.
24. Logging never blocks the UI thread.

## Structure

25. The core has no UI dependency and builds on Linux.
26. App code talks to the debug log only through `observe::emit`.
27. No network access.
28. Duplicates are blocked when another non-damaged account on the same platform
    has the same non-empty email, or when neither has an email and both have the
    same username (including two empty usernames).
29. Passwords are never compared for duplicate detection or change tracking.
