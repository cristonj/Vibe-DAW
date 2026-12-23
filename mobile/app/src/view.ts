/** Lane width in points at a zoom level. */
export const laneWidth = (visible: number, duration: number, zoom: number) =>
  Math.max(
    visible,
    Math.min(14000, Math.max(visible, duration * 18) * zoom),
  );

/** Where to scroll so the point under the fingers stays there while the lane
 * grows or shrinks. `to` follows fingers that also slide. */
export function anchorScroll(
  x: number,
  oldLength: number,
  newLength: number,
  scroll: number,
  to = x,
  visible = 0,
) {
  const target = ((scroll + x) * newLength) / Math.max(1, oldLength) - to;
  return Math.max(0, Math.min(Math.max(0, newLength - visible), target));
}

/** Follow lets go while someone looks elsewhere, and picks up again once the
 * playhead is back in view. */
export const headInView = (head: number, scroll: number, visible: number) =>
  head >= scroll && head <= scroll + visible;
