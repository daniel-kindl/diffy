// The width of the file list in pixels. The limits are those of settings.rs.
export const MIN_WIDTH = 220;
export const MAX_WIDTH = 900;
const STEP = 16;

export function clampWidth(width: number): number {
  return Math.round(Math.min(MAX_WIDTH, Math.max(MIN_WIDTH, width)));
}

/** The width after a key on the separator, or `undefined` when the key is another one. */
export function widthForKey(key: string, width: number): number | undefined {
  if (key === "ArrowLeft") return clampWidth(width - STEP);
  if (key === "ArrowRight") return clampWidth(width + STEP);
  if (key === "Home") return MIN_WIDTH;
  return key === "End" ? MAX_WIDTH : undefined;
}
