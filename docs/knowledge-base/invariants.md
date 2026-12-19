# Invariants

Break one only deliberately, with the owner's agreement and updated docs.

## Secrets

1. A stored password is never displayed or placed in any control's text.
2. `Account` carries no password; plaintext leaves `vault` only as a borrowed
   slice inside `with_password`'s callback.
3. Keys and plaintext live in `SecretBuf`; names and usernames in `Zeroizing`.
4. At most one decrypted password is cached, and it is wiped on expiry,
   replacement, edit, delete, settings change and lock.
5. Secret edit fields are listed in `SECRET_FIELDS` and wiped when their page
   goes.
6. Nothing secret, and no account name or username, can be expressed in an
   `Event`.
7. A password goes on the clipboard only with the history, cloud and monitor
   exclusion formats.
8. The clipboard is cleared only if Latchkey still owns it, and clearing is
   retried if it is busy. This relies on passwords being the only thing the app
   ever writes to it: adding any other clipboard write breaks the ownership test.

## Storage

9. Every sensitive value is encrypted before it reaches SQLite.
10. Each ciphertext's AAD identifies vault, field and row.
11. Each encryption uses a fresh random nonce.
12. Multi-value updates that must agree are one transaction.
13. `secure_delete` and `synchronous = FULL` stay on.
14. Unauthenticated values from the file are bounded before use (KDF costs).
15. Damaged or forged security settings fall back to the defaults.
16. One damaged row does not stop the others loading.
17. `create` never overwrites an existing file.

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
