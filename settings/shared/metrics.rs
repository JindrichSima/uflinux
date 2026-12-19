//! The spacing both Settings interfaces agree on. A page is drawn by the plain
//! GTK shell and by the libadwaita window from the same sources, so the column it
//! builds has to carry the same margins in either, or the page visibly moves when
//! the user opens the same setting in the other window.

/// Left and right margin of a page's column.
pub const PAGE_MARGIN_HORIZONTAL: i32 = 24;
/// Space above a page's first group.
pub const PAGE_MARGIN_TOP: i32 = 20;
/// Space below a page's last group.
pub const PAGE_MARGIN_BOTTOM: i32 = 20;
