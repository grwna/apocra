# Invariants

Break one only deliberately, with the owner's agreement and updated docs.

## Secrets

1. A stored password is never displayed or placed in any control's text.
2. `Account` carries no password; plaintext password leaves `vault` only as a
   borrowed slice inside `with_password`'s callback. (Email and username are not
   passwords and are stored on `Account`.)
3. Keys and plaintext live in `SecretBuf`; platforms, emails, usernames and tag
   names in `Zeroizing`.
4. At most one decrypted password is cached, and it is wiped on expiry,
   replacement, edit, delete, settings change and lock. Email and username copies
   do not use or disturb this cache.
5. Secret edit fields are listed in `SECRET_FIELDS` and wiped when their page
   goes.
6. Nothing secret, and no platform, email, username or tag name, can be expressed
   in an `Event`.
7. Passwords, emails and usernames go on the clipboard only with the history,
   cloud and monitor exclusion formats.
8. The clipboard is cleared only if Apocra still owns it, and clearing is
   retried if it is busy. The app writes only three kinds of value to it:
   passwords, emails and usernames.

## Storage

9. Every sensitive value is encrypted before it reaches SQLite.
10. Each ciphertext's AAD identifies vault, field and row.
11. Each encryption uses a fresh random nonce.
12. Multi-value updates that must agree (bulk renames, tag deletions, account
    deletions with tombstones, master-password changes with `key_history`) are
    one transaction.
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
