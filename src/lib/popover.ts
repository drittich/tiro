/** How far (px) to move a popover sideways so it stays at least `margin` inside a viewport `viewport` wide. */
export function keepInside(left: number, width: number, viewport: number, margin = 8): number {
  const overflow = left + width - (viewport - margin);
  if (overflow > 0) return -Math.min(overflow, Math.max(0, left - margin));
  return left < margin ? margin - left : 0;
}

/** A Svelte action: shifts the element sideways, once shown, so none of it is off the screen's edges. */
export function onScreen(node: HTMLElement) {
  const rect = node.getBoundingClientRect();
  const shift = keepInside(rect.left, rect.width, document.documentElement.clientWidth);
  if (shift) node.style.translate = `${shift}px 0`;
}
