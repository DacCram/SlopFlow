// Single-owner build switch. SlopFlow is used by exactly one person (Windows 11, English only), so
// upstream UI that only matters to other users is hidden, not deleted: flip PERSONAL to `false`
// and everything below comes back (keeps upstream merges trivial).

export const PERSONAL = true;

/** Sidebar sections hidden in the personal build (still defined in SECTIONS_CONFIG). */
export const HIDDEN_SECTIONS: readonly string[] = ["general", "postprocessing"];

/** True when a section should be hidden from the sidebar. */
export const isHiddenSection = (id: string): boolean =>
  PERSONAL && HIDDEN_SECTIONS.includes(id);

/** Show an upstream-only control? Always true outside the personal build. */
export const showUpstreamOnly = (): boolean => !PERSONAL;
