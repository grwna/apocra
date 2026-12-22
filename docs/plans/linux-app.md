# Linux app

Status: **deferred**; do not build until the owner asks. It would be built last; see the [roadmap](roadmap.md). Needs
[platform split](archive/platform-split.md).

> **Implementing agent:** updating the docs is part of this task, including the
> [required README section](#required-readme-section). Re-read the earlier plans
> as built before starting: they may differ from what is written here.

## Goal

A native Linux app with the same vault format and features as the Windows app,
except the tray.

## Non-goals

- Tray icon, popup, `--tray`, and the X button setting. Closing the window quits.
- Flatpak, AppImage or distro packages (later).
- macOS, phones.
- Changing the Windows app's look or behaviour.

## Targets

- **GTK 4**, using only API available in **4.6** (`gtk4` crate with `v4_6`), no
  libadwaita.
- Build and develop on **Ubuntu 22.04** (the owner tests on it under WSL2).
- Intended for mainstream distros with GTK ≥ 4.6 and glibc ≥ 2.35, such as Ubuntu
  22.04+, Debian 12+, Linux Mint 21+, and current Fedora, Arch and openSUSE
  Tumbleweed. Distros older than that are unsupported.

## Behaviour

Everything the Windows app has by then, in one main window, with these
differences:

| Area | Linux |
|---|---|
| Data | `$XDG_DATA_HOME/latchkey`, default `~/.local/share/latchkey`, same layout as Windows |
| Permissions | Set `umask 077` at startup, so folders are `0700` and files `0600`, journals included. In the default location, tighten looser permissions at startup |
| `--tray` | Ignored |
| Close | Quits, after clearing the clipboard |
| `--debug` | Logs to the launching terminal's standard error |
| Theme "System" | The desktop's colour-scheme preference from the settings portal; light if unavailable |
| Saving preferences | Keep the stored X button choice, so a vault moved back to Windows is unchanged |

Vault files are interchangeable between the two apps.

## Plans built before this one

| Plan | On Linux |
|---|---|
| [Restyle](archive/restyle.md) | The design guide as GTK CSS, with the embedded font |
| [New settings](new-settings.md) | Lock on logind `Lock`/`PrepareForSleep` and screen-saver activation. "Start when I sign in" writes `~/.config/autostart/latchkey.desktop`, honouring `Hidden=true`; with no tray it starts **minimised**, which a compositor may ignore. Compact rows and the same fixed blue accent as on Windows |
| [Password generator](password-generator.md), [encrypted backup](encrypted-backup.md) | Same behaviour |
| [Secrets](archive/secrets.md) | Same behaviour, with tabs on the list |
| [CSV import](archive/csv-import.md) | Same format and behaviour, with a GTK file chooser |

## Design

`crates/linux/`, package `latchkey-gtk`, implementing `Platform` and its own
pages over `latchkey-app`.

### Clipboard

- Offer plain text together with `x-kde-passwordManagerHint` = `secret`. Never
  write the primary selection.
- Clear only if the clipboard is still ours (`is_local`).
- **Clear before quitting.** GTK can hand clipboard contents to a clipboard
  manager when an app exits.
- **First step, a spike:** check that clearing works from an unfocused or
  minimised window under Wayland and X11. If it does not, stop and tell the owner
  before building further.

### Time and locking

- `now_ms` uses `CLOCK_BOOTTIME`, which counts suspend. GLib timeouts do not.
- After resume, evaluate the deadline at once: subscribe to logind's
  `PrepareForSleep`. Where that is missing (including possibly WSL), evaluate on
  window focus and before handling any action. Do not poll.
- Activity: key, button and scroll controllers on the window in the capture phase.
- `SIGINT`, `SIGTERM` and `SIGHUP` run the normal shutdown.

### Secrets

- Use GTK's password entry widgets. Copy entered text into `SecretBuf` at once and
  clear the entry. GTK's own copies cannot be guaranteed wiped.
- In core, give `SecretBuf` a Linux implementation: `mmap`, `mlock`,
  `MADV_DONTDUMP`, `munmap`. Locking stays best effort.
- Call `prctl(PR_SET_DUMPABLE, 0)` at startup to limit core dumps and debugger
  attachment.

### Other

- One process per data directory or `--vault` path: a file lock decides, and
  `GApplication` raises the existing window.
- The account list uses `GtkListView`.
- Key derivation stays off the main thread; results return through the GLib main
  loop.
- Sync uses the shared code. Explain common firewall settings (such as `ufw`) on
  the page; never change them.
- Ship a `.desktop` file and icons.
- New dependencies: `gtk4`, `libc`. Nothing else without asking.

### Build, CI and release

- Needs `libgtk-4-dev`. Default workspace members must still build without it.
- CI on `ubuntu-22.04`: build, lint, test, and start the app under a virtual
  display and quit it.
- Smoke-start that same binary in Debian, Fedora and Arch containers. This shows
  it launches, not that it behaves.
- Releases add `latchkey-<tag>-linux-x86_64.tar.gz` (binary, desktop file, icons,
  install notes), in the checksum files.
- Follow the [platform policy](../releasing.md#platforms): experimental at first,
  and a failing Linux build does not hold back a Windows release.

## Required README section

Add a "Linux" section stating the dependencies, how to build and run, supported
distros, and every item in
[linux-version-limitations](../gaps/linux-version-limitations.md) that still
applies. Say which desktops were actually tested.

## Steps

1. Clipboard spike.
2. Crate, window, unlock and account list.
3. Account editing, tags, filters, profiles.
4. Secrets, permissions, time, signals.
5. Sync pages.
6. CI, release, docs.

## Testing

Behaviour is covered by the `app` tests. For the UI, write a manual checklist in
`../testing.md` covering every page, clipboard clearing (focused, unfocused, on
quit, on lock), auto-lock across suspend, file permissions, second launch and sync
with a Windows PC. Record which items were run, on what, and which were not.

## Documentation updates

`../architecture.md`, `../security.md`, `../design-decisions.md`,
`../runbook.md`, `../development.md`, `../testing.md`, `../../README.md`,
`AGENTS.md` and the knowledge base. Update the gap file and the roadmap.
