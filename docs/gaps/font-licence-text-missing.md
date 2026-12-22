# Inter licence text is not shipped

**What.** The exe embeds Inter (SIL Open Font License 1.1), but the licence text
and copyright notice are not in the repository or the release.

**Where.** `assets/fonts/`, `docs/releasing.md`.

**Evidence.** `assets/fonts/` holds only the two `.ttf` files. Not reproduced; found by reading.

**Impact.** Redistributing the fonts without the licence text does not meet the
OFL's notice requirement.

**Possible fix.** Add `OFL.txt` from the Inter release next to the fonts and
include it in the release archive.
