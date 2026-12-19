# Limitations of a Linux version

The Linux app is not built. These are limits of its intended design, to be revised
once it is.

**What.** The Linux app will protect less than the Windows one in some ways, and
will be tested less.

**Where.** The Linux app, not yet written.

**Evidence.** Expected from how Linux desktops work. None of it has been tried.

**Impact.**

| Area | Limitation |
|---|---|
| Clipboard history | No universal way to opt out. Only tools honouring the KDE hint will skip passwords; others may keep them |
| Clipboard clearing | Behaviour under Wayland for an unfocused window is unverified. A manager's saved copy is not removed |
| WSL | WSLg shares the clipboard with Windows, so copies may reach Windows clipboard history |
| X11 | Other programs in the session can read the clipboard and watch keystrokes |
| Memory | Locking depends on system limits; GTK keeps its own unwiped copies |
| Auto-lock | Without logind, a lock due during suspend happens on the next focus or action, so the window may show until then |
| Start at sign-in | Opens a window, at best minimised; ignored by bare window managers |
| Desktop integration | No tray or popup. Look and dark mode vary between desktops |
| Distros | Needs GTK 4.6 and glibc 2.35 or newer. Source builds or a tarball only, no packages |
| Testing | The owner can test only Ubuntu 22.04 under WSL2, which is not GNOME, KDE or a real Wayland or X11 desktop. No end-to-end test. Other distros get a start-up check only |

**Possible fix.** Test on real desktops (a virtual machine would cover GNOME and
KDE), add Flatpak packaging, and add automated UI tests.
