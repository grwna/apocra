# The Settings page has room for only about one more setting

**What.** The page is a single non-scrolling column.

**Where.** `Page::Settings` in `Surface::layout` (`crates/win/src/ui/pages.rs`);
minimum window 560×600 in `WM_GETMINMAXINFO` (`crates/win/src/ui/app.rs`).

**Evidence.** Estimated from the layout constants, not measured on screen: the
page needs about 473 px of roughly 560 px of client height at 96 DPI, and a row
takes about 71 px.

**Impact.** A second new setting would push the buttons, including Quit, off the
smallest window. The end-to-end test checks for this.

**Possible fix.** Two columns, scrolling, grouping into sub-pages, or a taller
minimum.
